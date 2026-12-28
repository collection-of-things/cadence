//! Where everything in Now Playing stands, for a style, what is open in it, and a window.

use cadence_ambient::LiquidLook;
use cadence_ui::metrics;
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui_player::{EDGE_H, PILL_ART, PILL_H, SNUG_H, under_h};

use super::rooms::{self, Room};

/// Left, top, width and height, in the window's points.
pub type Place = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Lyrics,
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub style: NowPlayingStyle,
    /// The window has no room for a style: a plain bar with the column over it.
    pub snug: bool,
    /// The cover of the song that is on. `None` where the player shows its own.
    pub cover: Option<Place>,
    pub cover_radius: f32,
    /// The last point the covers beside it may reach, where a column stands.
    pub covers_end: f32,
    pub player: Place,
    /// The song's name where the player does not say it.
    pub title: Option<Place>,
    pub title_size: f32,
    pub column: Option<Place>,
    pub lyric_size: f32,
    pub centred: bool,
    pub look: LiquidLook,
    /// What Shore and Atrium have besides.
    pub room: Room,
}

/// The least room a style is laid out in.
const SNUG_W: f32 = 640.0;
const SNUG_H_MAX: f32 = 480.0;
/// Room kept above the content for the buttons in the corner.
pub(super) const TOP: f32 = 62.0;
/// How far the lyrics' own text stands in from their place.
const LYRIC_INSET: f32 = 8.0;

/// `left` is where the page starts: 0, or the sidebar's far edge while that is over it.
/// `poster` says that the lyrics have no words to show, which matters only to Verse.
pub fn plan(style: NowPlayingStyle, column: Option<Column>, poster: bool, left: f32, w: f32, h: f32) -> Plan {
    let a = (w - left).max(1.0);
    let plan = if a < SNUG_W || h < SNUG_H_MAX {
        snug(style, column, left, a, h)
    } else {
        match style {
            NowPlayingStyle::Gallery => gallery(column, left, a, h),
            NowPlayingStyle::Verse => verse(column.filter(|c| *c == Column::Queue || !poster), left, a, h),
            NowPlayingStyle::Deck => deck(column, left, a, h),
            NowPlayingStyle::Shore => rooms::shore(column, left, a, h),
            NowPlayingStyle::Atrium => rooms::atrium(column, poster, left, a, h),
        }
    };
    Plan { look: in_window(plan.look, left, a, w), ..plan }
}

/// Styles say where light and calm go in the page's points; the field wants shares of the window.
fn in_window(look: LiquidLook, left: f32, a: f32, w: f32) -> LiquidLook {
    let x = |share: f32| (left + share * a) / w;
    let [l, t, r, b] = look.calm;
    LiquidLook { light: [x(look.light[0]), look.light[1]], calm: [x(l), t, x(r), b], ..look }
}

fn snug(style: NowPlayingStyle, column: Option<Column>, left: f32, a: f32, h: f32) -> Plan {
    let bar_w = (a - 20.0).max(320.0);
    let bar_y = h - 10.0 - SNUG_H;
    let room = (bar_y - TOP - 14.0).max(0.0);
    let side = room.min(a - 48.0).max(0.0);
    Plan {
        style,
        snug: true,
        cover: (column.is_none() && side >= 60.0).then_some([left + (a - side) / 2.0, TOP + (room - side) / 2.0, side, side]),
        cover_radius: 12.0,
        covers_end: f32::INFINITY,
        player: [left + 10.0, bar_y, bar_w, SNUG_H],
        title: None,
        title_size: 0.0,
        column: column.map(|which| {
            let top = metrics::TOPBAR_H + if which == Column::Queue { 8.0 } else { 0.0 };
            [left + 16.0, top, a - 32.0, (bar_y - 8.0 - top).max(0.0)]
        }),
        lyric_size: 26.0,
        centred: false,
        look: LiquidLook { calm: [0.0, 0.0, 1.0, 1.0], calming: if column.is_some() { 0.6 } else { 0.2 }, ..LiquidLook::default() },
        room: Room::default(),
    }
}

/// A framed cover with its player under it, as one block. The lyrics have the other half of the
/// window; without them the block has the middle to itself.
fn gallery(column: Option<Column>, left: f32, a: f32, h: f32) -> Plan {
    const GAP: f32 = 22.0;
    // The player is lower under a wide cover, which leaves the cover more room still.
    let fit = |player_h: f32| {
        let room = h - TOP - 26.0 - GAP - player_h;
        room.min(a * if column.is_some() { 0.36 } else { 0.46 }).min(760.0)
    };
    let player_h = under_h(fit(under_h(0.0)).max(320.0));
    let side = fit(player_h);
    let block_w = side.max(320.0);
    let block_h = side + GAP + player_h;
    let middle = left + a * if column.is_some() { 0.25 } else { 0.5 };
    let x = (middle - block_w / 2.0).max(left + 28.0);
    let y = TOP + (h - TOP - 26.0 - block_h) / 2.0;
    let from = (a * 0.47).max(x - left + block_w + 32.0);
    // Large words need the room. In a list it would only part each song from its time.
    let column_w = (a - from - 24.0).min(if column == Some(Column::Queue) { 840.0 } else { 1320.0 });
    // A short cover keeps to the start of its block, where the title starts too.
    let cover_x = x + (block_w - side) / 2.0;
    Plan {
        style: NowPlayingStyle::Gallery,
        snug: false,
        cover: Some([cover_x, y, side, side]),
        cover_radius: 14.0,
        covers_end: f32::INFINITY,
        player: [x, y + side + GAP, block_w, player_h],
        title: None,
        title_size: 0.0,
        column: column.map(|_| [left + from, metrics::TOPBAR_H, column_w, h - metrics::TOPBAR_H - 28.0]),
        // The heart of its side, and still smaller than Verse's in every window.
        lyric_size: (a * 0.034).min(h * 0.058).clamp(26.0, 62.0),
        centred: false,
        look: LiquidLook {
            light: [(cover_x - left + side / 2.0) / a, (y + side * 0.42) / h],
            reach: 0.95,
            scale: 1.0,
            glass: 1.0,
            calm: [from / a, 0.0, 1.0, 1.0],
            calming: if column.is_some() { 0.6 } else { 0.0 },
            level: 1.0,
        },
        room: Room::default(),
    }
}

/// The words are the page. The cover is small, in a pill of glass with the player.
fn verse(column: Option<Column>, left: f32, a: f32, h: f32) -> Plan {
    let pill_w = (a - 40.0).min(1180.0);
    let (pill_x, pill_y) = (left + (a - pill_w) / 2.0, h - 22.0 - PILL_H);
    let inset = (PILL_H - PILL_ART) / 2.0;
    let margin = (a * 0.08).max(36.0);
    let bottom = pill_y - 10.0;
    let words_w = (a - 2.0 * margin).min(1500.0);
    let words = [left + margin, TOP + 8.0, words_w, bottom - TOP - 28.0];
    let split = a >= 900.0;
    let (column_place, title) = match column {
        Some(Column::Lyrics) => (Some([left + margin - LYRIC_INSET, metrics::TOPBAR_H, words_w, bottom - metrics::TOPBAR_H]), None),
        Some(Column::Queue) if split => {
            let from = a * 0.54;
            let place = [left + from, metrics::TOPBAR_H + 8.0, (a - from - 32.0).min(720.0), bottom - metrics::TOPBAR_H - 16.0];
            (Some(place), Some([words[0], words[1], from - margin - 40.0, words[3]]))
        }
        Some(Column::Queue) => (Some([left + 24.0, metrics::TOPBAR_H + 8.0, a - 48.0, bottom - metrics::TOPBAR_H - 16.0]), None),
        None => (None, Some(words)),
    };
    Plan {
        style: NowPlayingStyle::Verse,
        snug: false,
        cover: Some([pill_x + inset, pill_y + inset, PILL_ART, PILL_ART]),
        cover_radius: PILL_ART / 2.0,
        covers_end: f32::INFINITY,
        player: [pill_x, pill_y, pill_w, PILL_H],
        title,
        title_size: (a * 0.085).clamp(48.0, 132.0),
        column: column_place,
        lyric_size: (a * 0.042).clamp(34.0, 72.0),
        centred: false,
        look: LiquidLook {
            light: [0.7, 0.4],
            reach: 1.15,
            scale: 0.78,
            glass: 1.35,
            calm: if column == Some(Column::Queue) { [0.5, 0.0, 1.0, 1.0] } else { [0.0, 0.1, 0.8, 0.9] },
            calming: if column.is_some() { 0.68 } else { 0.5 },
            level: 1.0,
        },
        room: Room::default(),
    }
}

/// The queue as a row of covers through the middle, the song's name and the lyrics as captions
/// under it, and the player along the whole bottom edge.
fn deck(column: Option<Column>, left: f32, a: f32, h: f32) -> Plan {
    let margin = (a * 0.03).clamp(24.0, 48.0);
    let player_y = h - 14.0 - EDGE_H;
    let title_size = (a * 0.019).clamp(20.0, 30.0);
    let title_h = title_size * 2.4;
    let lyrics = column == Some(Column::Lyrics);
    let queue = column == Some(Column::Queue);
    let captions_h = if lyrics { (h * 0.23).clamp(120.0, 280.0) } else { 0.0 };
    let room = player_y - TOP - title_h - captions_h - 44.0;
    let side = room.min(a * if queue { 0.27 } else { 0.4 }).clamp(80.0, 640.0);
    let middle = left + a * if queue { 0.27 } else { 0.5 };
    let block_h = side + 22.0 + title_h + captions_h;
    let y = TOP + ((player_y - 14.0 - TOP - block_h) / 2.0).max(0.0);
    let title_y = y + side + 22.0;
    let title_w = (a * if queue { 0.42 } else { 0.7 }).min(900.0);
    let from = a * 0.54;
    let captions_w = (a * 0.58).min(1100.0);
    let column_place = match column {
        Some(Column::Lyrics) => Some([left + (a - captions_w) / 2.0, title_y + title_h, captions_w, captions_h]),
        Some(Column::Queue) => {
            let place = [left + from, metrics::TOPBAR_H + 8.0, (a - from - margin).min(720.0), player_y - metrics::TOPBAR_H - 28.0];
            Some(place)
        }
        None => None,
    };
    Plan {
        style: NowPlayingStyle::Deck,
        snug: false,
        cover: Some([middle - side / 2.0, y, side, side]),
        cover_radius: 12.0,
        covers_end: if queue { left + from - 20.0 } else { f32::INFINITY },
        player: [left + margin, player_y, a - 2.0 * margin, EDGE_H],
        title: Some([middle - title_w / 2.0, title_y, title_w, title_h]),
        title_size,
        column: column_place,
        lyric_size: (a * 0.021).clamp(22.0, 34.0),
        centred: lyrics,
        look: LiquidLook {
            light: [(middle - left) / a, (y + side * 0.5) / h],
            reach: 0.7,
            scale: 1.25,
            glass: 0.9,
            calm: if queue { [from / a, 0.0, 1.0, 1.0] } else { [0.12, title_y / h, 0.88, 1.0] },
            calming: 0.55,
            level: 0.92,
        },
        room: Room::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(a: Place, b: Place) -> bool {
        a[0] + a[2] <= b[0] + 0.5 || b[0] + b[2] <= a[0] + 0.5 || a[1] + a[3] <= b[1] + 0.5 || b[1] + b[3] <= a[1] + 0.5
    }

    /// Every window from 720 by 460 to 2560 by 1600, at every zoom from 50% to 200%.
    #[test]
    fn nothing_overlaps_or_leaves_any_window() {
        let sizes = [
            (720.0, 460.0),
            (820.0, 1180.0),
            (1024.0, 700.0),
            (1280.0, 800.0),
            (1440.0, 900.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (2560.0, 700.0),
        ];
        for (px_w, px_h) in sizes {
            for zoom in [0.5, 0.8, 1.0, 1.25, 1.5, 2.0] {
                let (w, h): (f32, f32) = (px_w / zoom, px_h / zoom);
                for sidebar in [false, true] {
                    let left = if sidebar { metrics::sidebar_w(w) } else { 0.0 };
                    for style in NowPlayingStyle::ALL {
                        for column in [None, Some(Column::Lyrics), Some(Column::Queue)] {
                            for poster in [false, true] {
                                let plan = plan(style, column, poster, left, w, h);
                                let at = format!("{style:?} {column:?} poster {poster} sidebar {sidebar} in {w}x{h}: {plan:?}");
                                let parts = [
                                    ("player", Some(plan.player)),
                                    ("column", plan.column),
                                    ("title", plan.title),
                                    // Verse keeps its cover in the player, and one that melts lies under everything.
                                    (
                                        "cover",
                                        plan.cover.filter(|_| plan.snug || style != NowPlayingStyle::Verse && plan.room.melt.is_none()),
                                    ),
                                ];
                                for (name, place) in parts {
                                    let Some([x, y, pw, ph]) = place else { continue };
                                    if name == "player" && plan.snug && w - left < 340.0 {
                                        continue;
                                    }
                                    assert!(x >= left - 0.5 && x + pw <= w + 0.5 && y >= 0.0 && y + ph <= h + 0.5, "{name} leaves {at}");
                                    assert!(pw > 0.0 && ph > 0.0, "{name} has no size, {at}");
                                }
                                for (i, (a_name, a)) in parts.iter().enumerate() {
                                    for (b_name, b) in &parts[i + 1..] {
                                        if let (Some(a), Some(b)) = (a, b) {
                                            assert!(apart(*a, *b), "{a_name} and {b_name} overlap, {at}");
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
