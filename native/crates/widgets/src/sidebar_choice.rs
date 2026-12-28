//! The sidebar's styles to choose from, each as a small print of the window's left side.

use cadence_ui::prefs::SidebarStyle;
use cadence_ui::{Ui, font, tokens};
use rune::{Color, Cursor, El, Tx, col, el, row, text};

const W: f32 = 112.0;
const H: f32 = 124.0;
/// The width of the sidebar in the print.
const SIDE: f32 = 66.0;
const COVERS: [(u8, u8, u8); 6] =
    [(0x8a, 0x6a, 0xb4), (0xe0, 0xa4, 0x62), (0x4b, 0x8f, 0x9c), (0xb8, 0x4c, 0x5c), (0xe8, 0xdf, 0xcc), (0x5c, 0x8a, 0x54)];

fn ink(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

fn patch(x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) -> El {
    el().absolute(x, y).size(w, h).radius(radius).fill(color)
}

fn cover(at: usize) -> Color {
    let (r, g, b) = COVERS[at % COVERS.len()];
    Color::srgb_u8(r, g, b)
}

/// A sign and a word.
fn line(y: f32, w: f32, alpha: f32) -> [El; 2] {
    [patch(9.0, y - 2.0, 4.0, 4.0, 1.5, ink(alpha)), patch(17.0, y - 1.25, w, 2.5, 1.25, ink(alpha))]
}

fn sidebar(ui: &Ui, style: SidebarStyle) -> Vec<El> {
    let [far, near, paper] = ui.room.light();
    let service = |y: f32, side: f32| patch(7.0, y, side, side, side * 0.28, tokens().svc_apple);
    let mut out = Vec::new();
    match style {
        SidebarStyle::Classic => {
            out.push(crate::record::mark(ui.room, 9.0).absolute(8.0, 14.0));
            out.push(patch(20.0, 16.0, 18.0, 3.0, 1.5, ink(0.9)));
            out.push(patch(5.0, 26.0, SIDE - 10.0, 14.0, 4.0, ink(0.1)));
            out.push(service(29.0, 8.0).ml(1.0));
            out.push(patch(20.0, 31.75, 22.0, 2.5, 1.25, ink(0.85)));
            out.push(patch(8.0, 47.0, 10.0, 2.0, 1.0, ink(0.35)));
            out.push(patch(5.0, 52.0, SIDE - 10.0, 10.0, 3.0, ink(0.13)));
            out.extend(line(57.0, 18.0, 0.9));
            out.push(patch(9.0, 55.0, 4.0, 4.0, 1.5, near));
            out.extend(line(68.0, 22.0, 0.55));
            out.push(patch(8.0, 78.0, 12.0, 2.0, 1.0, ink(0.35)));
            out.extend([(87.0, 16.0), (98.0, 21.0), (109.0, 18.0)].into_iter().flat_map(|(y, w)| line(y, w, 0.55)));
        }
        SidebarStyle::Neat => {
            out.push(crate::record::mark(ui.room, 9.0).absolute(SIDE - 17.0, 9.0));
            out.push(service(23.0, 9.0));
            out.push(patch(20.0, 26.0, 26.0, 3.0, 1.5, ink(0.9)));
            out.push(patch(5.0, 37.0, SIDE - 10.0, 10.0, 3.5, ink(0.15)));
            out.extend(line(42.0, 18.0, 0.9));
            out.push(patch(9.0, 40.0, 4.0, 4.0, 1.5, near));
            out.extend([(52.0, 14.0), (62.0, 20.0)].into_iter().flat_map(|(y, w)| line(y, w, 0.55)));
            out.push(patch(8.0, 72.0, 10.0, 2.0, 1.0, ink(0.35)));
            for (at, w) in [24.0, 17.0, 28.0, 20.0].into_iter().enumerate() {
                let y = 79.0 + at as f32 * 10.0;
                out.push(patch(8.0, y, 7.0, 7.0, 2.0, cover(at)));
                out.push(patch(19.0, y + 2.25, w, 2.5, 1.25, ink(0.55)));
            }
        }
        SidebarStyle::Spaces => {
            out.push(service(20.0, 9.0));
            out.push(patch(20.0, 23.0, 26.0, 3.0, 1.5, ink(0.9)));
            let step = 18.0;
            for at in 0..6 {
                let (x, y) = (7.0 + (at % 3) as f32 * step, 35.0 + (at / 3) as f32 * 14.0);
                out.push(patch(x, y, 16.0, 12.0, 3.5, ink(if at == 0 { 0.2 } else { 0.08 })));
                out.push(patch(x + 5.5, y + 3.5, 5.0, 5.0, 2.0, if at == 0 { near } else { ink(0.6) }));
            }
            for at in 0..6 {
                out.push(patch(7.0 + (at % 3) as f32 * step, 67.0 + (at / 3) as f32 * step, 16.0, 16.0, 3.5, cover(at)));
            }
            for (at, color) in [tokens().svc_apple, tokens().svc_youtube, tokens().svc_local].into_iter().enumerate() {
                let side = if at == 0 { 9.0 } else { 6.5 };
                let x = 21.0 + at as f32 * 13.0;
                out.push(patch(x - side / 2.0, 113.0 - side / 2.0, side, side, side * if at == 1 { 0.5 } else { 0.28 }, color));
            }
        }
        SidebarStyle::Stack => {
            out.push(service(20.0, 9.0));
            out.push(patch(20.0, 23.0, 26.0, 3.0, 1.5, ink(0.9)));
            out.push(patch(9.0, 38.0, 5.0, 5.0, 2.5, near));
            out.extend(
                [(0.95, 20.0), (0.5, 16.0), (0.5, 24.0)]
                    .into_iter()
                    .enumerate()
                    .map(|(at, (alpha, w))| patch(20.0, 39.0 + at as f32 * 9.0, w, 3.5, 1.75, ink(alpha))),
            );
            let spine = |x: f32, y: f32, h: f32| el().absolute(7.0 + x, y).size(46.0, h).radius(1.75);
            out.push(spine(0.0, 68.0, 7.0).linear_gradient(std::f32::consts::FRAC_PI_2, [(0.0, far), (1.0, near)]));
            for (at, (x, h)) in [(0.0, 7.0), (2.5, 8.0), (6.0, 7.0), (2.5, 9.0)].into_iter().enumerate() {
                let y = 76.0 + [0.0, 8.0, 17.0, 25.0][at];
                if at == 2 {
                    out.push(patch(7.0 + x + 42.0, y + 0.75, 5.5, 5.5, 2.75, paper));
                }
                out.push(spine(x, y, h).fill(cover(at)));
            }
        }
    }
    out
}

fn print(ui: &Ui, style: SidebarStyle) -> El {
    let page = W - SIDE;
    let light = ui.room.light();
    let page = el()
        .absolute(SIDE, 4.0)
        .size(page + 12.0, H - 8.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .linear_gradient(2.4, [(0.0, light[0].alpha(0.5)), (0.32, light[1].alpha(0.22)), (0.62, Color::TRANSPARENT)])
        .child(patch(8.0, 14.0, 22.0, 4.0, 2.0, ink(0.85)))
        .child(patch(8.0, 28.0, 26.0, 26.0, 4.0, cover(1).alpha(0.8)))
        .child(patch(8.0, 60.0, 26.0, 26.0, 4.0, cover(2).alpha(0.8)))
        .child(patch(4.0, H - 24.0, 60.0, 11.0, 5.5, ink(0.2)));
    el().key("print")
        .size(W, H)
        .radius(11.0)
        .clip_rounded(11.0)
        .fill(ui.room.frame())
        .border(1.0, ink(0.1))
        .a11y_hidden()
        .child(page)
        .children(sidebar(ui, style))
}

/// All of them, in one row.
pub fn choices(ui: &Ui) -> El {
    let paper = ui.room.light()[2];
    let t = tokens();
    let one = |style: SidebarStyle| {
        let on = ui.prefs.sidebar_style == style;
        col()
            .key(format!("sidebar-style-{}", style.slug()))
            .role("button")
            .label(format!("{} sidebar", style.label()))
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
                if ui.prefs.sidebar_style != style {
                    ui.change_prefs(|prefs| prefs.sidebar_style = style);
                }
            })
    };
    // Two and two where a small window has no room for four.
    row().key("sidebar-styles").role("group").label("Sidebar").wrap().gap(8.0).children(SidebarStyle::ALL.map(one))
}
