//! One set of proportions from the sidebar to the welcome.
use cadence_ui::{Room, Ui, font, tokens};
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, text};

use crate::silk::{Silk, silk};

pub fn display(size: f32) -> TextStyle {
    TextStyle { tracking: -0.048 * size, line_height: size * 1.12, ..TextStyle::new(size, 770.0) }
}

pub fn mark(room: Room, width: f32) -> El {
    stack(room, width, 1.0)
}

pub fn stack(room: Room, width: f32, spread: f32) -> El {
    discs(room, width, spread, None)
}

/// Fan the two edges out during the first paint of the real sidebar. No timer,
/// input gate or delayed content. Subsequent mounts see the settled positions.
#[derive(Clone)]
pub struct Startup([rune::Live<[f32; 2]>; 2]);

impl Default for Startup {
    fn default() -> Self {
        Self([rune::Live::new([4.56, -2.68]), rune::Live::new([-4.56, 2.68])])
    }
}

impl Startup {
    pub fn finish(&self) {
        for edge in &self.0 {
            edge.snap([0.0, 0.0]);
        }
    }
    pub fn brand(&self, room: Room, moves: bool) -> El {
        if !moves {
            self.finish();
        }
        let edges = self.clone();
        discs(room, 29.0, 1.0, Some(self)).on_visible(move |_: &mut Ui, visible: bool, tx: &mut Tx| {
            if visible {
                for edge in &edges.0 {
                    edge.set([0.0, 0.0]);
                }
            }
            tx.live_only();
        })
    }
}

fn discs(room: Room, width: f32, spread: f32, startup: Option<&Startup>) -> El {
    let r = width / 2.92;
    let mut stack = el().key("record").size(width, 2.54 * r).a11y_hidden().inert();
    for (i, c) in room.light().into_iter().enumerate() {
        let offset = (i as f32 - 1.0) * spread;
        let mut disc = el()
            .key(format!("pressing-{i}"))
            .absolute((1.0 + offset) * 0.46 * r, (1.0 - offset) * 0.27 * r)
            .size(2.0 * r, 2.0 * r)
            .radius(r)
            .fill(c);
        if let Some(start) = startup
            && i != 1
        {
            disc = disc.live_offset(start.0[i / 2].smooth_with(rune::Anim::new(rune::Curve::tween(0.095, rune::Easing::EASE_OUT))));
        }
        if i == 2 {
            let hole = (0.20 * r).max(1.15);
            disc = disc.center().child(el().size(hole * 2.0, hole * 2.0).radius(hole).fill(room.stage()));
        }
        stack = stack.child(disc);
    }
    stack
}

/// A little print of the player with its sidebar, sleeve, and disc.
pub fn choices(ui: &Ui, size: f32) -> El {
    let mut list = row().key("rooms").role("group").label("Room light").gap(12.0).center_y();
    for room in Room::ALL {
        let [far, near, paper] = room.light();
        let on = ui.room == room;
        let h = size * 0.61;
        let w = size * 0.32;
        let picture = el()
            .key("preview")
            .size(size, h)
            .radius(11.0)
            .fill(room.frame())
            .child(mark(room, size * 0.135).absolute(size * 0.055, h * 0.1))
            .child(el().absolute(size * 0.05, h * 0.43).size(size * 0.14, 2.0).radius(1.0).fill(paper.alpha(0.6)))
            .child(el().absolute(size * 0.05, h * 0.55).size(size * 0.10, 2.0).radius(1.0).fill(paper.alpha(0.3)))
            .child(el().absolute(size * 0.24, 4.0).size(size * 0.76 - 4.0, h - 8.0).clip_rounded(8.0).child(silk(
                "light",
                [size * 0.76 - 4.0, h - 8.0],
                room.light(),
                room.stage(),
                Silk::card(size * 0.76 - 4.0, h - 8.0),
            )))
            .child(
                el().absolute(size * 0.56, h * 0.18)
                    .size(w, w)
                    .radius(w * 0.5)
                    .fill(near)
                    .center()
                    .child(el().size(w * 0.33, w * 0.33).radius(w * 0.17).fill(paper)),
            )
            .child(el().absolute(size * 0.38, h * 0.18).size(w, w).radius(4.0).gradient(paper, far))
            .child(el().absolute(size * 0.31, h * 0.81).size(size * 0.59, 3.0).radius(1.5).fill(paper.alpha(0.5)))
            .a11y_hidden();
        list = list.child(
            col()
                .key(format!("room-{}", room.name()))
                .role("button")
                .label(room.name())
                .checked(on)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .gap(7.0)
                .radius(14.0)
                .focus_ring(2.0, 3.0, tokens().focus_ring)
                .press_scale(0.97)
                .hover_group()
                .child(el().padding(3.0).radius(14.0).fill(if on { paper } else { Color::TRANSPARENT }).child(picture))
                // The check stands beside the name, so that the name stays where it is.
                .child(
                    row()
                        .center_y()
                        .child(crate::icon(crate::Icon::Check, 13.0, paper).absolute(-17.0, 2.0).opacity(if on { 1.0 } else { 0.0 }))
                        .child(
                            text(room.name())
                                .key("name")
                                .font(font::small(650.0))
                                .color(if on { paper } else { tokens().t2 })
                                .group_color(Color::WHITE),
                        ),
                )
                .on_press(move |ui: &mut Ui, tx: &mut Tx| ui.choose_room(room, tx)),
        );
    }
    list
}

/// A record on a sleeve. The sheen follows the radius, so nothing needs to spin while listening.
pub fn vinyl(light: cadence_ui::Light, side: f32) -> El {
    let [far, near, paper] = light;
    pressing(light, side, 24).child(
        el().key("label")
            .size(side * 0.36, side * 0.36)
            .radius(side * 0.18)
            .center()
            .linear_gradient(30.0, [(0.0, far), (0.74, near), (1.0, paper)])
            .child(el().size(side * 0.046, side * 0.046).radius(side * 0.023).fill(Color::srgb_u8(13, 12, 16))),
    )
}

/// A record without its label and with only its outer `grooves`, for one that shows no more than its edge.
pub(crate) fn pressing([_, _, paper]: cadence_ui::Light, side: f32, grooves: usize) -> El {
    let black = Color::srgb_u8(13, 12, 16);
    let mut disc = el()
        .key("vinyl")
        .size(side, side)
        .radius(side * 0.5)
        .center()
        .a11y_hidden()
        .linear_gradient(
            34.0,
            [
                (0.0, black),
                (0.21, black),
                (0.38, Color::srgb_u8(59, 55, 64)),
                (0.49, black),
                (0.66, black),
                (0.81, Color::srgb_u8(47, 44, 55)),
                (1.0, black),
            ],
        )
        .border(1.0, paper.alpha(0.35));
    for i in 0..grooves {
        let inset = side * (0.024 + i as f32 * 0.0115);
        let width = side - 2.0 * inset;
        disc = disc.child(
            el().key(format!("groove-{i}"))
                .absolute(inset, inset)
                .size(width, width)
                .radius(width / 2.0)
                .border(0.7, Color::WHITE.alpha(if i % 6 == 0 { 0.19 } else { 0.058 })),
        );
    }
    disc
}

/// Match only a pointer-initiated change, and only on the docked bar.
pub fn docked(ui: &Ui, cover: El, size: f32, id: &str) -> El {
    let frame = el().key(format!("docked-art-{id}")).size(size, size).child(cover);
    if let Some(source) = &ui.feature::<crate::state::WidgetsState>().landing {
        frame
            .animated_changes()
            .matched(source.clone())
            .matched_motion(rune::Spring::from_response(0.35, 0.96))
            .transition(rune::Transition::none())
    } else {
        frame
    }
}

/// Opt back into motion for the cover alone under the otherwise instant page.
pub fn sleeve(art: El, id: &str) -> El {
    travels(art, format!("sleeve-{id}"))
}

/// The record in that sleeve, which travels with it. Put it before the sleeve, so that it lies
/// under it on the way too. A sleeve without a record in sight has an empty one, from which the next
/// page's record can come out.
pub fn inside(disc: El, id: &str) -> El {
    travels(disc, format!("record-{id}"))
}

fn travels(part: El, id: String) -> El {
    part.animated_changes().transition(rune::Transition::none()).matched(id).matched_motion(rune::Spring::from_response(0.36, 0.94))
}
