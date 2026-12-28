//! Shore and Atrium, the two styles where the cover is the room and not a picture on its wall.
//!
//! Shore: the cover reaches the window's edges at the left and ends in a round bay of the liquid,
//! and the lyrics stand along that shore. Atrium: the cover is as high as the window, and everything
//! else lies on one sheet of glass that grows out of the player.

use cadence_ambient::LiquidLook;
use cadence_glass::Glass;
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui::{Ui, metrics};
use cadence_ui_player::{CARD_H, SHEET_H};
use rune::{El, el};

use super::plan::{Column, Place, Plan, TOP};

/// How a cover ends where it does not end at the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Melt {
    /// In a round bay cut from its right side, `reach` points from `centre`, which is measured from
    /// the cover's corner.
    Bay { centre: [f32; 2], reach: f32 },
    /// In a bay from each side.
    Bays,
    /// To the left and right.
    Sides,
    /// Downwards, in a window that is higher than wide.
    Foot,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub melt: Option<Melt>,
    /// Atrium's glass, with the player and the column on it.
    pub sheet: Option<Place>,
    /// The radius of the curve the lyrics stand along, 0 for none.
    pub arc: f32,
}

/// The distance of what floats from the window's edges.
const EDGE: f32 = 20.0;
/// A window lower than this share of its width has the cover beside the rest, a higher one above it.
const TALL: f32 = 0.92;

pub fn shore(column: Option<Column>, left: f32, a: f32, h: f32) -> Plan {
    let tall = h > a * TALL;
    // A bay needs something in it. Without a column the cover has the middle.
    let alone = column.is_none();
    let from = a * 0.57;
    let cover = match (tall, alone) {
        (true, _) => [left, 0.0, a, h * if alone { 0.8 } else { 0.52 }],
        (false, true) => {
            let side = h.min(a);
            [left + (a - side) / 2.0, 0.0, side, h]
        }
        (false, false) => [left, 0.0, h.min(a * 0.64), h],
    };
    let beside = !tall && !alone && from >= 470.0;
    let card_w = (a - 2.0 * EDGE).min((a * 0.09 + 325.0).clamp(420.0, 560.0));
    let middle = if beside { (cover[2] * 0.44).max(card_w / 2.0 + EDGE + 4.0) } else { a / 2.0 };
    let card_y = h - EDGE - 6.0 - CARD_H;
    let bottom = if beside { h - 28.0 } else { card_y - 10.0 };
    let (column_x, column_y) = if tall { (a * 0.06, h * 0.42) } else { (from, metrics::TOPBAR_H) };
    let column_w = (a - column_x - if tall { column_x } else { 30.0 }).min(1040.0);
    let arc = if tall || column != Some(Column::Lyrics) { 0.0 } else { h.max(700.0) * 0.95 };
    let melt = match (tall, alone) {
        (true, _) => Melt::Foot,
        (false, true) => Melt::Bays,
        (false, false) => {
            // The bay is clear a little before the words begin.
            let reach = h * 0.95;
            Melt::Bay { centre: [(from - 10.0).min(cover[2]) + reach, h * 0.47], reach }
        }
    };
    Plan {
        style: NowPlayingStyle::Shore,
        snug: false,
        cover: Some(cover),
        cover_radius: 0.0,
        covers_end: f32::INFINITY,
        player: [left + middle - card_w / 2.0, card_y, card_w, CARD_H],
        title: None,
        title_size: 0.0,
        column: column.map(|which| {
            let top = column_y + if which == Column::Queue { 8.0 } else { 0.0 };
            [left + column_x, top, column_w, bottom - top]
        }),
        lyric_size: if tall { (a * 0.04).clamp(26.0, 44.0) } else { (a * 0.0265).clamp(26.0, 64.0) },
        centred: false,
        look: LiquidLook {
            light: if tall { [0.5, 0.4] } else { [0.5, 0.34] },
            reach: 1.0,
            scale: 0.9,
            glass: 1.15,
            calm: if tall { [0.0, 0.45, 1.0, 1.0] } else { [from / a, 0.0, 1.0, 1.0] },
            calming: if alone { 0.0 } else { 0.74 },
            level: 1.0,
        },
        room: Room { melt: Some(melt), sheet: None, arc },
    }
}

pub fn atrium(column: Option<Column>, wordless: bool, left: f32, a: f32, h: f32) -> Plan {
    let tall = h > a * TALL;
    let sheet_w = if tall { (a - 2.0 * EDGE).min(720.0) } else { (a * 0.22 + 130.0).clamp(340.0, 720.0) };
    let pad = (sheet_w * 0.06).clamp(20.0, 32.0);
    let foot = SHEET_H + pad + pad * 0.6;
    let most = if tall { h * 0.6 } else { h - 2.0 * EDGE };
    let sheet_h = match column {
        None => foot,
        // Nothing to read: a line that says so, and the picture has the rest.
        Some(Column::Lyrics) if wordless => (foot + 150.0).min(most),
        Some(_) => most.max(foot + 60.0),
    };
    let sheet_x = if tall { (a - sheet_w) / 2.0 } else { a - EDGE - sheet_w };
    let sheet_y = h - EDGE - sheet_h;
    // The player stands at the same place whatever is open above it.
    let player = [left + sheet_x + pad, h - EDGE - pad * 0.6 - SHEET_H, sheet_w - 2.0 * pad, SHEET_H];
    let cover = if tall {
        [left, 0.0, a, h * if column.is_some() { 0.62 } else { 0.82 }]
    } else {
        let side = h.min(a * 0.8);
        let free = a - sheet_w - EDGE;
        let middle = if column.is_some() { (free / 2.0).max(a * 0.4) } else { a / 2.0 };
        [left + (middle - side / 2.0).max(0.0), 0.0, side, h]
    };
    let top = sheet_y + if column == Some(Column::Queue) { 22.0 } else { 6.0 };
    let [_, player_y, inner, _] = player;
    // Up Next's rows have their own space at the sides.
    let out = if column == Some(Column::Queue) { 14.0 } else { 8.0 };
    Plan {
        style: NowPlayingStyle::Atrium,
        snug: false,
        cover: Some(cover),
        cover_radius: 0.0,
        covers_end: f32::INFINITY,
        player,
        title: None,
        title_size: 0.0,
        column: column.map(|_| [player[0] - out, top, inner + 2.0 * out, player_y - 18.0 - top]),
        lyric_size: (sheet_w * 0.074).min((player_y - top) * 0.11).clamp(24.0, 54.0),
        centred: false,
        look: LiquidLook {
            light: [(cover[0] - left + cover[2] / 2.0) / a, 0.42],
            reach: 1.1,
            scale: 1.1,
            glass: 1.0,
            calm: [(sheet_x / a).max(0.0), 0.0, 1.0, 1.0],
            calming: 0.3,
            level: 1.0,
        },
        room: Room {
            melt: Some(if tall { Melt::Foot } else { Melt::Sides }),
            sheet: Some([left + sheet_x, sheet_y, sheet_w, sheet_h]),
            arc: 0.0,
        },
    }
}

/// The sheet itself, under the player and the column. It grows out of the player's part and goes
/// back into it.
pub fn sheet(ui: &Ui, plan: &Plan, column: Option<Column>) -> Option<El> {
    let [x, y, width, height] = plan.room.sheet?;
    // A resize lands at once, and only another height for another content flows.
    let shape = match column {
        None => 0,
        Some(_) if height < plan.player[3] + 230.0 => 1,
        Some(_) => 2,
    };
    let glass = Glass::THICK
        .flowing(
            el().key("glass").absolute(x, y).size(width, height).radius(30.0).continuous_corners().instant_changes(),
            "atrium-sheet",
            shape,
        )
        .inert()
        .a11y_hidden();
    // Under the player, which comes first in the tree for the keyboard, and over the cover.
    Some(super::room(ui, el().key("npf-sheet").absolute(0.0, 0.0).child(glass), 0.0).inert().paint_order(-1))
}

const _: () = assert!(TOP > EDGE);
