//! The player's styles to choose from, each as a small print of the page's lower edge.

use cadence_ui::prefs::PlayerStyle;
use cadence_ui::{Ui, font, tokens};
use rune::{Color, Cursor, El, Tx, col, el, row, text};

const W: f32 = 148.0;
const H: f32 = 84.0;
/// The bar's inset in the print, and the width it leaves.
const X: f32 = 8.0;
const IN: f32 = W - 2.0 * X;

fn ink(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

fn dot(x: f32, y: f32, side: f32, color: Color) -> El {
    el().absolute(x - side / 2.0, y - side / 2.0).size(side, side).radius(side / 2.0).fill(color)
}

fn line(x: f32, y: f32, w: f32, h: f32, color: Color) -> El {
    el().absolute(x, y - h / 2.0).size(w, h).radius(h / 2.0).fill(color)
}

/// A pane of the bar, from the player's own left edge.
fn pane(x: f32, y: f32, w: f32, h: f32, radius: f32) -> El {
    el().absolute(x, y)
        .size(w, h)
        .radius(radius)
        .continuous_corners()
        .gradient(Color::srgb_u8(0x4a, 0x49, 0x50).alpha(0.94), Color::srgb_u8(0x2e, 0x2d, 0x33).alpha(0.94))
        .border(0.75, ink(0.3))
}

/// Previous, play and next around `x`.
fn transport(x: f32, y: f32, play: Color) -> [El; 3] {
    [dot(x - 9.0, y, 3.0, ink(0.75)), dot(x, y, 6.0, play), dot(x + 9.0, y, 3.0, ink(0.75))]
}

fn tools(right: f32, y: f32, count: usize) -> impl Iterator<Item = El> {
    (0..count).map(move |at| dot(right - at as f32 * 6.5, y, 3.0, ink(0.55)))
}

fn seek(x: f32, y: f32, w: f32, played: Color) -> [El; 2] {
    [line(x, y, w, 2.0, ink(0.22)), line(x, y, w * 0.4, 2.0, played)]
}

/// The player itself, on a canvas as wide as the page and at its lower edge.
fn player(ui: &Ui, style: PlayerStyle) -> Vec<El> {
    let [far, near, paper] = ui.room.light();
    let cover =
        |x: f32, y: f32, side: f32, radius: f32| el().absolute(x, y - side / 2.0).size(side, side).radius(radius).gradient(near, far);
    let words = |x: f32, y: f32| [line(x, y - 2.5, 17.0, 2.0, ink(0.85)), line(x, y + 2.5, 12.0, 1.5, ink(0.45))];
    let bottom = H - 7.0;
    let mut out = Vec::new();
    match style {
        PlayerStyle::Capsule => {
            let y = bottom - 9.0;
            out.push(pane(X, bottom - 18.0, IN, 18.0, 9.0));
            out.extend(transport(X + 20.0, y, ink(0.95)));
            out.push(cover(X + 38.0, y, 12.0, 3.0));
            out.push(line(X + 54.0, y - 3.0, 22.0, 2.0, ink(0.85)));
            out.extend(seek(X + 54.0, y + 3.0, 42.0, ink(0.85)));
            out.extend(tools(X + IN - 9.0, y, 3));
        }
        PlayerStyle::Islands => {
            let y = bottom - 9.0;
            out.push(pane(X, bottom - 18.0, 41.0, 18.0, 9.0));
            out.push(pane(X + 44.0, bottom - 18.0, 52.0, 18.0, 9.0));
            out.push(pane(X + 99.0, bottom - 18.0, IN - 99.0, 18.0, 9.0));
            out.push(cover(X + 3.0, y, 12.0, 6.0));
            out.extend(words(X + 18.0, y));
            out.extend(transport(X + 70.0, y - 3.0, ink(0.95)));
            out.extend(seek(X + 53.0, y + 4.5, 34.0, ink(0.85)));
            out.extend(tools(X + IN - 10.0, y, 3));
        }
        PlayerStyle::Classic => {
            let y = bottom - 13.0;
            out.push(pane(X, bottom - 26.0, IN, 26.0, 6.0));
            out.push(cover(X + 5.0, y, 16.0, 3.0));
            out.extend(words(X + 25.0, y));
            out.extend(seek(X + 48.0, y - 6.0, 38.0, ink(0.85)));
            out.extend(transport(X + 67.0, y + 3.0, paper));
            out.extend(tools(X + IN - 8.0, y, 4));
        }
        PlayerStyle::Slim => {
            let y = bottom - 7.5;
            out.push(pane(X, bottom - 17.0, IN, 17.0, 6.0));
            out.extend(seek(X + 5.0, bottom - 14.0, IN - 10.0, ink(0.85)));
            out.push(cover(X + 5.0, y, 9.0, 2.0));
            out.extend(words(X + 17.0, y));
            out.extend(transport(X + 67.0, y, paper));
            out.extend(tools(X + IN - 8.0, y, 4));
        }
        PlayerStyle::Pocket => {
            let y = bottom - 9.0;
            let x = X + IN - 62.0;
            out.push(pane(x, bottom - 18.0, 62.0, 18.0, 9.0));
            out.push(cover(x + 3.0, y, 12.0, 6.0));
            out.extend(words(x + 18.0, y));
            out.push(dot(x + 42.0, y, 6.0, ink(0.95)));
            out.extend(tools(x + 53.0, y, 1));
        }
        PlayerStyle::Trail => {
            let y = bottom - 7.5;
            let top = bottom - 18.0;
            let head = 58.0;
            out.push(pane(X, top, IN, 18.0, 6.0));
            out.push(
                el().absolute(X, top)
                    .size(head, 18.0)
                    .corners([6.0, 0.0, 0.0, 6.0])
                    .linear_gradient(std::f32::consts::FRAC_PI_2, [(0.0, far.alpha(0.1)), (0.8, near.alpha(0.6)), (1.0, near.alpha(0.0))]),
            );
            out.push(line(X + 4.0, top + 0.5, head - 4.0, 1.25, paper.alpha(0.9)));
            out.push(cover(X + head - 6.5, top, 13.0, 6.5).border(0.75, paper));
            out.push(dot(X + head, top, 3.0, ui.room.stage()));
            out.extend(words(X + 6.0, y));
            out.extend(transport(X + 74.0, y, paper));
            out.extend(tools(X + IN - 8.0, y, 4));
        }
    }
    out
}

fn print(ui: &Ui, style: PlayerStyle) -> El {
    let covers = [(0x6a, 0x5a, 0x8c), (0xb9, 0x8a, 0x5e), (0x3f, 0x6c, 0x78), (0x8c, 0x45, 0x52)];
    let shelf = covers.into_iter().enumerate().map(|(at, (r, g, b))| {
        el().absolute(X + at as f32 * 34.0, 8.0).size(30.0, 30.0).radius(4.0).fill(Color::srgb_u8(r, g, b).alpha(0.75))
    });
    let names = (0..4).flat_map(|at| {
        let x = X + at as f32 * 34.0;
        [line(x, 44.0, 22.0, 2.0, ink(0.34)), line(x, 49.0, 15.0, 2.0, ink(0.18))]
    });
    el().key("print")
        .size(W, H)
        .radius(11.0)
        .clip_rounded(11.0)
        .fill(ui.room.stage())
        .border(1.0, ink(0.1))
        .a11y_hidden()
        .children(shelf)
        .children(names)
        .children(player(ui, style))
}

/// All of them, in two rows of three.
pub fn choices(ui: &Ui) -> El {
    let paper = ui.room.light()[2];
    let t = tokens();
    let one = |style: PlayerStyle| {
        let on = ui.prefs.player_style == style;
        col()
            .key(format!("player-style-{}", style.slug()))
            .role("button")
            .label(style.label())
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
                if ui.prefs.player_style != style {
                    ui.change_prefs(|prefs| prefs.player_style = style);
                }
            })
    };
    let rows = PlayerStyle::ALL
        .chunks(3)
        .enumerate()
        .map(|(at, styles)| row().key(format!("row-{at}")).gap(12.0).children(styles.iter().map(|style| one(*style))));
    col().key("player-styles").role("group").label("Player").gap(12.0).children(rows)
}
