//! The docked player in its six styles. Each lays the same parts out on glass in its own way and
//! says which of them it has no room for; those are in the card that its last button opens, so
//! every style reaches everything at every width.

use std::sync::Arc;

use cadence_glass::Glass;
use cadence_protocol::TrackRef;
use cadence_ui::prefs::PlayerStyle;
use cadence_ui::{Ui, metrics, tokens};
use cadence_widgets::{art::artwork, motion};
use rune::{AnimExt, Color, Curve, Easing, El, Transition, Tx, col, el, row};

use crate::bar::{
    CLASSIC_H, Classic, TIP_ROOM, Tool, Words, classic, cover, elsewhere, favourite_tool, from_service, opens, save_tool, seen, sliding,
    time_text, view_tools, words,
};
use crate::controls::{SeekLook, TransportLook, playheads, seek_slider, seek_slider_in, transport, volume_control};
use crate::device::device_picker;
use crate::state::ROLL_RADIUS;

const PREFIX: &str = "docked";
/// The room every style stands at the bottom of.
pub const HOST_H: f32 = metrics::PLAYER_H;

/// A set of the player's parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts(u16);

impl Parts {
    pub const NONE: Self = Self(0);
    pub const PREVIOUS: Self = Self(1);
    /// Shuffle and repeat.
    pub const SIDES: Self = Self(1 << 1);
    pub const SEEK: Self = Self(1 << 2);
    pub const TIMES: Self = Self(1 << 3);
    pub const FAVOURITE: Self = Self(1 << 4);
    pub const SAVE: Self = Self(1 << 5);
    pub const SERVICE: Self = Self(1 << 6);
    pub const DEVICE: Self = Self(1 << 7);
    pub const VOLUME: Self = Self(1 << 8);
    pub const LYRICS: Self = Self(1 << 9);
    pub const QUEUE: Self = Self(1 << 10);
    pub const FULL: Self = Self(1 << 11);

    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
    pub const fn has(self, part: Self) -> bool {
        self.0 & part.0 != 0
    }
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The parts there are for what is on now.
    fn there(ui: &Ui) -> Self {
        let mut parts =
            [Self::PREVIOUS, Self::SIDES, Self::SEEK, Self::TIMES, Self::DEVICE, Self::VOLUME, Self::LYRICS, Self::QUEUE, Self::FULL]
                .into_iter()
                .fold(Self::NONE, Self::with);
        if let Some(track) = ui.player.track() {
            parts = parts.with(Self::FAVOURITE);
            if save_tool(ui, PREFIX, track).is_some() {
                parts = parts.with(Self::SAVE);
            }
            if elsewhere(ui).is_some() {
                parts = parts.with(Self::SERVICE);
            }
        }
        parts
    }
}

const TOOL_W: f32 = 34.0;
const SIDES_W: f32 = 84.0;
const RAIL: f32 = 84.0;
/// The width from which a player's parts are drawn a size larger.
const ROOMY: f32 = 1140.0;
const WIDE_RAIL: f32 = 104.0;
const VOLUME_W: f32 = 32.0 + 4.0 + RAIL + 8.0 + 2.0;

/// What one style shows at one width.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub style: PlayerStyle,
    /// The width of the player.
    pub w: f32,
    pub shown: Parts,
    /// What there is besides: the card holds it.
    pub missing: Parts,
    time_w: f32,
}

impl Fit {
    pub fn of(ui: &Ui, style: PlayerStyle, bar_w: f32) -> Self {
        let there = Parts::there(ui);
        let time_w = if ui.player.snapshot.duration_ms >= 3_600_000.0 { 60.0 } else { 45.0 };
        let times = 2.0 * (time_w + 8.0);
        let w = match style {
            PlayerStyle::Capsule => share(bar_w, 1080.0),
            PlayerStyle::Trail => share(bar_w, 1240.0),
            PlayerStyle::Pocket => bar_w.min(364.0),
            _ => bar_w,
        };
        // A wide stage's player stands further from the sides than it did, and its parts closer: the
        // same parts still fit. A narrow one gives that room to the title.
        let spare = if bar_w > 812.0 { 8.0 } else { 0.0 };
        // In the order in which they are worth their room.
        let after_views = [
            (Parts::SIDES, SIDES_W),
            (Parts::FAVOURITE, TOOL_W),
            (Parts::TIMES, times),
            (Parts::FULL, TOOL_W),
            (Parts::VOLUME, VOLUME_W),
            (Parts::DEVICE, TOOL_W),
            (Parts::SAVE, TOOL_W),
            (Parts::SERVICE, TOOL_W),
        ];
        let views = [(Parts::QUEUE, TOOL_W), (Parts::LYRICS, TOOL_W)];
        let shown = match style {
            PlayerStyle::Classic => {
                let look = Classic::at(true, bar_w);
                let mut shown = Parts::SEEK.with(Parts::PREVIOUS).with(Parts::LYRICS).with(Parts::QUEUE).with(Parts::FULL);
                if !look.tiny {
                    shown =
                        [Parts::SIDES, Parts::TIMES, Parts::FAVOURITE, Parts::SAVE, Parts::SERVICE].into_iter().fold(shown, Parts::with);
                }
                if look.output {
                    shown = shown.with(Parts::DEVICE).with(Parts::VOLUME);
                }
                shown
            }
            PlayerStyle::Capsule => {
                let order = views.into_iter().chain([(Parts::PREVIOUS, 42.0)]).chain(after_views);
                choose(w + spare - 330.0, there, Parts::SEEK, order)
            }
            PlayerStyle::Islands if w < TWO_ISLANDS => {
                choose(w - 300.0, there, Parts::NONE, [(Parts::PREVIOUS, 42.0)].into_iter().chain(views))
            }
            PlayerStyle::Islands => {
                // Shuffle and repeat stand over the line, which is longer than they are.
                let given = Parts::SEEK.with(Parts::PREVIOUS).with(Parts::SIDES);
                choose(w + spare - 8.0 * 2.0 - 176.0 - 256.0 - 24.0, there, given, views.into_iter().chain(after_views.into_iter().skip(1)))
            }
            PlayerStyle::Slim => {
                let order = views.into_iter().chain(after_views);
                choose(w + spare - 34.0 - 46.0 - 128.0 - 128.0 - 32.0, there, Parts::SEEK.with(Parts::PREVIOUS), order)
            }
            PlayerStyle::Trail => {
                let order = views.into_iter().chain(after_views);
                choose(w + spare - 34.0 - 140.0 - 128.0 - 32.0, there, Parts::SEEK.with(Parts::PREVIOUS), order)
            }
            PlayerStyle::Pocket => Parts::NONE,
        };
        let missing = there.without(shown);
        Self { style, w, shown: there.without(missing), missing, time_w }
    }

    fn has(self, part: Parts) -> bool {
        self.shown.has(part)
    }

    fn height(self) -> f32 {
        match self.style {
            PlayerStyle::Classic => CLASSIC_H,
            PlayerStyle::Slim => 66.0,
            _ => 72.0,
        }
    }

    fn roomy(self) -> bool {
        self.w >= ROOMY
    }

    fn rail(self) -> f32 {
        if self.roomy() { WIDE_RAIL } else { RAIL }
    }

    /// How wide the buttons at the end are.
    fn end_w(self) -> f32 {
        let buttons = [Parts::DEVICE, Parts::LYRICS, Parts::QUEUE, Parts::FULL].into_iter().filter(|part| self.has(*part)).count();
        let buttons = buttons + usize::from(!self.missing.is_empty());
        (buttons as f32 * TOOL_W + if self.has(Parts::VOLUME) { VOLUME_W - RAIL + self.rail() } else { 0.0 } - 2.0).max(0.0)
    }

    fn keep_w(self) -> f32 {
        let buttons = [Parts::SAVE, Parts::FAVOURITE, Parts::SERVICE].into_iter().filter(|part| self.has(*part)).count();
        if buttons == 0 { 0.0 } else { buttons as f32 * TOOL_W + 6.0 }
    }

    fn transport(self, plain: bool) -> TransportLook {
        TransportLook { previous: self.has(Parts::PREVIOUS), sides: self.has(Parts::SIDES), plain, ..TransportLook::bar(false) }
    }
}

const TWO_ISLANDS: f32 = 600.0;

/// All of the room up to `whole`, and a little under half of what is beyond it: a large window has a
/// wider player that still stands free of the edges.
fn share(room: f32, whole: f32) -> f32 {
    room.min(whole + (room - whole).max(0.0) * 0.45).round()
}

/// As many of `order` as `room` holds beside what is `given`. Where some part has no place, one
/// button more does.
fn choose(room: f32, there: Parts, given: Parts, order: impl IntoIterator<Item = (Parts, f32)>) -> Parts {
    let order: Vec<_> = order.into_iter().filter(|(part, _)| there.has(*part)).collect();
    let listed = order.iter().fold(given, |all, (part, _)| all.with(*part));
    let whole: f32 = order.iter().map(|(_, w)| w).sum();
    let mut left = if whole > room || !there.without(listed).is_empty() { room - TOOL_W } else { room };
    order.into_iter().fold(given, |shown, (part, w)| {
        if w > left {
            return shown;
        }
        left -= w;
        shown.with(part)
    })
}

/// The width the docked player has, and how far it is from the stage's edges.
fn place(ui: &Ui, window_w: f32) -> (f32, f32) {
    let stage_w = ui.stage_w(window_w);
    // The shell reserves the base 10 pt inset on both sides, so the player narrows inside that room
    // rather than moving its host. With room to spare it is as far from the sides as from the foot.
    let inset = (14.0 + (stage_w - 1200.0) * 0.02).clamp(14.0, metrics::PLAYER_INSET).round();
    ((stage_w - 2.0 * inset).max(320.0), inset - 10.0)
}

pub fn fit(ui: &Ui, window_w: f32) -> Fit {
    Fit::of(ui, ui.prefs.player_style, place(ui, window_w).0)
}

/// The player docked at the bottom of the stage. Its parts are where they belong at once; only the
/// glass and the cover travel when the style changes.
pub fn docked(ui: &Ui, window_w: f32) -> El {
    let (bar_w, side) = place(ui, window_w);
    let fit = Fit::of(ui, ui.prefs.player_style, bar_w);
    let h = fit.height();
    let (panes, contents) = match fit.style {
        PlayerStyle::Capsule => capsule(ui, fit),
        PlayerStyle::Islands => islands(ui, fit),
        PlayerStyle::Classic => {
            let look = Classic::at(true, bar_w);
            (vec![main_glass(fit, 22.0)], classic(ui, PREFIX, true, look, (!fit.missing.is_empty()).then(|| crate::more::button(ui))))
        }
        PlayerStyle::Slim => slim(ui, fit),
        PlayerStyle::Pocket => pocket(ui, fit),
        PlayerStyle::Trail => trail(ui, fit),
    };
    // The glass flows to its next shape, and the next contents come up once it is under way.
    let arrives = if ui.moves() { Transition::opacity() } else { Transition::none() };
    let contents = el()
        .key(format!("player-{}", fit.style.slug()))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .transition(Transition::asymmetric(arrives, Transition::none()))
        .transition_opacity_motion(Curve::tween(0.24, Easing::EASE_OUT).delay(0.09), rune::Anim::INSTANT)
        .animated_changes()
        .child(el().w_full().h_full().instant_changes().child(contents));
    let player = el()
        .key("docked-playerbar")
        .role("contentinfo")
        .label("Player")
        // The player lies over the page: what it doesn't use itself must not reach the page.
        .no_window_drag()
        .h(h)
        .hover_motion_within(motion::CONTROL, motion::CONTROL)
        .on_visible(|ui: &mut Ui, visible: bool, tx: &mut Tx| seen(ui, true, visible, tx))
        .children(panes)
        .child(contents);
    // The player's box follows the stage as it slides; the contents keep their final layout.
    let player = if fit.style == PlayerStyle::Pocket {
        player.w(fit.w).pin(None, Some(HOST_H - h), Some(0.0), None)
    } else {
        let most = if fit.w < bar_w { fit.w } else { f32::INFINITY };
        let player = player.w_full().mt(HOST_H - h);
        if most.is_finite() { player.max_w(most) } else { player }
    };
    row().key("docked-bar").pin(Some(side), Some(0.0), Some(side), None).h(HOST_H).justify_center().instant_changes().child(player)
}

/// A piece of the player's glass. It has the player's name in every style, so that it flows from
/// one to the next.
fn glass(el: El, name: &str, style: PlayerStyle, radius: f32) -> El {
    let shape = PlayerStyle::ALL.iter().position(|each| *each == style).unwrap_or(0) as u16;
    Glass::BAR.flowing(el.radius(radius).continuous_corners(), name, shape).inert().a11y_hidden()
}

fn main_glass(fit: Fit, radius: f32) -> El {
    glass(el().key("docked-glass").absolute(0.0, 0.0).w_full().h_full(), "player", fit.style, radius)
}

fn quiet() -> Color {
    tokens().on_glass
}

fn keep(ui: &Ui, fit: Fit) -> El {
    let mut keep = row().key("docked-keep").center_y().gap(2.0);
    let Some(track) = ui.player.track() else { return keep };
    if fit.has(Parts::SAVE) {
        keep = keep.children(save_tool(ui, PREFIX, track).map(|tool| tool.button(quiet())));
    }
    if fit.has(Parts::FAVOURITE) {
        keep = keep.child(favourite_tool(ui, PREFIX, track).button(quiet()));
    }
    if fit.has(Parts::SERVICE) {
        keep = keep.children(elsewhere(ui).map(|service| from_service(PREFIX, service, false)));
    }
    keep
}

/// The buttons at the player's end, `right` from its edge and `h` high.
fn end(ui: &Ui, fit: Fit) -> El {
    let [lyrics, queue, full] = view_tools(ui, PREFIX, true);
    let mut end = row().key("docked-right").center_y().gap(2.0);
    if fit.has(Parts::DEVICE) {
        end = end.child(device_picker(ui, "docked-device-trigger", quiet()));
    }
    if fit.has(Parts::VOLUME) {
        end = end.child(volume_control(ui, PREFIX, fit.rail()));
    }
    for (part, tool) in [(Parts::LYRICS, lyrics), (Parts::QUEUE, queue), (Parts::FULL, full)] {
        end = end.children(fit.has(part).then(|| tool.button(quiet())));
    }
    end.children((!fit.missing.is_empty()).then(|| crate::more::button(ui)))
}

/// The line with its times at both ends, where there is room for them.
fn seek_row(ui: &Ui, fit: Fit, w: f32) -> El {
    let line = row().key("docked-seek-row").w(w).h(18.0).center_y().gap(8.0).no_window_drag();
    if !fit.has(Parts::TIMES) {
        return line.child(seek_slider(ui, PREFIX, w));
    }
    let time = |name: &str, elapsed: bool, w: f32| time_text(ui, format!("docked-{name}"), elapsed).color(quiet()).min_w(0.0).w(w);
    // Under a title the line starts where the title does.
    let (first, first_w) = if fit.style == PlayerStyle::Capsule {
        let w = fit.time_w - 9.0;
        (time("elapsed", true, w).align(rune::Align::Start), w)
    } else {
        (time("elapsed", true, fit.time_w), fit.time_w)
    };
    line.child(first).child(seek_slider(ui, PREFIX, (w - first_w - fit.time_w - 16.0).max(60.0))).child(time(
        "remaining",
        false,
        fit.time_w,
    ))
}

/// `el` with its middle at `y` of the glass.
fn middle(el: El, x: f32, y: f32, h: f32) -> El {
    el.absolute(x, y - h / 2.0 + TIP_ROOM)
}

fn at_end(el: El, right: f32, y: f32, h: f32) -> El {
    el.h(h).pin(None, Some(y - h / 2.0 + TIP_ROOM), Some(right), None)
}

/// The cover and the words after it, no wider than they are.
fn song_line(ui: &Ui, set: Words, w: f32, size: f32, radius: f32) -> El {
    let parts =
        row().max_w(w).shrink().min_w(0.0).h(size).center_y().gap(11.0).child(cover(ui, true, size, radius)).child(words(ui, set, quiet()));
    opens(ui, PREFIX, true, parts)
}

fn song(ui: &Ui, set: Words, w: f32, size: f32, radius: f32) -> El {
    row().key("docked-now").w(w).h(size).center_y().child(song_line(ui, set, w, size, radius))
}

/// The controls, then the song over its line, then the rest: one piece of glass as round as it can
/// be.
fn capsule(ui: &Ui, fit: Fit) -> (Vec<El>, El) {
    const PAD: f32 = 16.0;
    // How far the parts stand from each other.
    let (cover_side, apart, pad) = if fit.roomy() { (52.0, 20.0, 20.0) } else { (44.0, 12.0, PAD) };
    let h = fit.height();
    let look = fit.transport(true);
    let end_w = fit.end_w();
    let lane_x = pad + look.width() + apart;
    let lane_w = fit.w - lane_x - apart - end_w - pad;
    let words_w = (lane_w - cover_side - 12.0 - fit.keep_w()).max(60.0);
    let lane = row()
        .items_start()
        .h(cover_side)
        .w(cover_side + 12.0 + words_w)
        .gap(12.0)
        .child(cover(ui, true, cover_side, 10.0))
        .child(row().key("lane-words").w(words_w).h(cover_side / 2.0).center_y().child(words(ui, Words::OneLine, quiet())));
    let start = [
        middle(transport(ui, PREFIX, look).h(36.0), pad, h / 2.0, 36.0),
        middle(opens(ui, PREFIX, true, lane), lane_x, h / 2.0, cover_side),
        middle(seek_row(ui, fit, words_w), lane_x + cover_side + 12.0, h / 2.0 + (cover_side * 0.3).round(), 18.0),
        middle(keep(ui, fit).h(32.0), lane_x + cover_side + 12.0 + words_w + 8.0, h / 2.0, 32.0),
    ];
    (vec![main_glass(fit, h / 2.0)], sliding(start, at_end(end(ui, fit), pad, h / 2.0, 32.0), end_w + pad, None))
}

/// The song, the controls over their line, and the rest, each on its own piece of glass.
fn islands(ui: &Ui, fit: Fit) -> (Vec<El>, El) {
    const GAP: f32 = 8.0;
    const COVER: f32 = 48.0;
    let h = fit.height();
    let start_glass = |w: f32| glass(el().key("docked-glass-start").absolute(0.0, 0.0).size(w, h), "player-start", fit.style, h / 2.0);
    let end_glass =
        |w: f32| glass(el().key("docked-glass-end").pin(None, Some(0.0), Some(0.0), None).size(w, h), "player-end", fit.style, h / 2.0);
    if fit.w < TWO_ISLANDS {
        let look = fit.transport(true);
        let end_w = 12.0 + look.width() + 6.0 + fit.end_w() + 12.0;
        let start_w = fit.w - GAP - end_w;
        let controls = row().key("docked-controls").center_y().gap(6.0).child(transport(ui, PREFIX, look)).child(end(ui, fit));
        let start = [middle(song(ui, Words::Small, start_w - 22.0, COVER, 24.0), 12.0, h / 2.0, COVER)];
        let panes =
            vec![glass(el().key("docked-glass").absolute(0.0, 0.0).size(start_w, h), "player", fit.style, h / 2.0), end_glass(end_w)];
        return (panes, sliding(start, at_end(controls, 12.0, h / 2.0, 36.0), end_w + GAP, None));
    }
    let end_w = 24.0 + fit.end_w();
    let rest = fit.w - 2.0 * GAP - end_w;
    // The line takes what the song leaves.
    let middle_w = (rest * 0.55).min((rest - 400.0).max(460.0)).clamp(256.0, 760.0);
    let start_w = (rest - middle_w).min(400.0);
    // In the middle of the page where both neighbours leave it there.
    let middle_x = ((fit.w - middle_w) / 2.0).clamp(start_w + GAP, (fit.w - end_w - GAP - middle_w).max(start_w + GAP));
    let look = fit.transport(true);
    let line_w = middle_w - 40.0;
    let start = [
        middle(transport(ui, PREFIX, look).h(34.0), middle_x + (middle_w - look.width()) / 2.0, 25.0, 34.0),
        middle(seek_row(ui, fit, line_w), middle_x + 20.0, 53.0, 18.0),
        middle(song(ui, Words::Small, start_w - 12.0 - fit.keep_w() - 10.0, COVER, 24.0), 12.0, h / 2.0, COVER),
        middle(keep(ui, fit).h(32.0), start_w - fit.keep_w() - 8.0, h / 2.0, 32.0),
    ];
    let panes = vec![
        start_glass(start_w),
        glass(el().key("docked-glass").absolute(middle_x, 0.0).size(middle_w, h), "player", fit.style, h / 2.0),
        end_glass(end_w),
    ];
    (panes, sliding(start, at_end(end(ui, fit), 12.0, h / 2.0, 32.0), end_w + GAP, None))
}

/// The song, the controls and the rest in one line whose middle is at `y`.
fn one_line(ui: &Ui, fit: Fit, y: f32, with_cover: bool) -> (Vec<El>, El, f32) {
    const PAD: f32 = 16.0;
    const COVER: f32 = 36.0;
    let look = fit.transport(false);
    let times = fit.has(Parts::TIMES).then(|| {
        let time = |name: &str, elapsed: bool| time_text(ui, format!("docked-{name}"), elapsed).color(quiet()).w(fit.time_w);
        row().key("docked-times").center_y().gap(8.0).mr(8.0).child(time("elapsed", true)).child(time("remaining", false))
    });
    let end_w = fit.end_w() + if times.is_some() { 2.0 * (fit.time_w + 8.0) } else { 0.0 };
    let tw = look.width();
    // The controls stand in the middle of the page where the rest leaves them there.
    let x = ((fit.w - tw) / 2.0).min(fit.w - PAD - end_w - 12.0 - tw);
    let song_w = (x - PAD - 12.0 - fit.keep_w()).max(60.0);
    let title = if with_cover {
        song_line(ui, Words::Small, song_w, COVER, 7.0)
    } else {
        opens(ui, PREFIX, true, row().max_w(song_w).min_w(0.0).h(COVER).center_y().child(words(ui, Words::Small, quiet())))
    };
    let line = row().key("docked-start").w(song_w + fit.keep_w()).h(COVER).center_y().gap(6.0).child(title).child(keep(ui, fit));
    let start = vec![middle(transport(ui, PREFIX, look).h(36.0), x, y, 36.0), middle(line, PAD, y, COVER)];
    let end = row().key("docked-end").center_y().children(times).child(end(ui, fit));
    (start, at_end(end, PAD, y, 32.0), end_w + PAD)
}

/// One low line of everything under a seek line as long as the player.
fn slim(ui: &Ui, fit: Fit) -> (Vec<El>, El) {
    let (mut start, end, end_w) = one_line(ui, fit, 39.0, true);
    let w = fit.w - 32.0;
    start.truncate(2);
    let line = middle(seek_slider_in(ui, PREFIX, w, SeekLook::Thin), 16.0, 9.0, 16.0);
    (vec![main_glass(fit, 20.0)], sliding(start, end, end_w, Some(line)))
}

/// What is needed most, in the corner. The button at its end opens the rest over it.
fn pocket(ui: &Ui, fit: Fit) -> (Vec<El>, El) {
    const COVER: f32 = 48.0;
    let h = fit.height();
    let look = fit.transport(true);
    let end_w = look.width() + 6.0 + fit.end_w();
    let controls = row().key("docked-controls").center_y().gap(6.0).child(transport(ui, PREFIX, look)).child(end(ui, fit));
    let start = [middle(song(ui, Words::Small, fit.w - 12.0 - 12.0 - end_w - 8.0, COVER, 24.0), 12.0, h / 2.0, COVER)];
    // How far the song is: a light along the lower edge. The line to seek in is in the card.
    let w = fit.w - 64.0;
    let heads = playheads(ui, "pocket", w);
    let progress = el()
        .key("pocket-line")
        .absolute(32.0, h - 3.5)
        .size(w, 2.0)
        .radius(1.0)
        .clip_rounded(1.0)
        .fill(Color::WHITE.alpha(0.1))
        .child(el().key("fill").size(w, 2.0).radius(1.0).fill(ui.room.light()[2].alpha(0.9)).live_offset(&heads.playing.fill));
    let progress = progress.inert().a11y_hidden();
    let contents = sliding(start, at_end(controls, 12.0, h / 2.0, 36.0), end_w + 16.0, None);
    (vec![main_glass(fit, h / 2.0)], el().key("pocket-parts").absolute(0.0, 0.0).w_full().h_full().child(progress).child(contents))
}

/// The song's cover is a record that rolls along the top of the glass, and the light of the room
/// lies in the glass where it has been.
fn trail(ui: &Ui, fit: Fit) -> (Vec<El>, El) {
    const R: f32 = ROLL_RADIUS;
    const CORNER: f32 = 24.0;
    // Above the glass there is half the record, and the time under the pointer over that.
    const ROOM: f32 = R + 28.0;
    let h = fit.height();
    let (start, end, end_w) = one_line(ui, fit, 44.0, false);
    // The record's middle goes from corner to corner.
    let w = fit.w - 2.0 * CORNER;
    let heads = playheads(ui, PREFIX, w);
    let [far, near, paper] = ui.room.light();
    let trail = |key: &str, line: &crate::state::SeekLine, seen: &rune::Live<f32>| {
        // A little of it runs ahead of the record.
        const AHEAD: f32 = 46.0;
        let long = w + CORNER;
        let head = long / (long + AHEAD);
        let across = std::f32::consts::FRAC_PI_2;
        el().key(format!("trail-{key}"))
            .absolute(0.0, 0.0)
            .size(long + AHEAD, h)
            .live_offset(&line.fill)
            .live_opacity(seen)
            .child(el().key("light").absolute(0.0, 0.0).size(long + AHEAD, h).linear_gradient(
                across,
                [(0.0, far.alpha(0.04)), (head * 0.6, far.alpha(0.13)), (head - 0.02, near.alpha(0.24)), (1.0, near.alpha(0.0))],
            ))
            // It is brightest under the record,
            .child(el().key("glow").absolute(long - 170.0, 0.0).size(340.0, h).radial_gradient(
                [0.5, 0.0],
                rune::RadialRadius::from([170.0, h * 1.1]),
                [(0.0, near.alpha(0.62)), (0.4, near.alpha(0.24)), (1.0, near.alpha(0.0))],
            ))
            // and in the groove that it follows.
            .child(
                el().key("groove")
                    .absolute(0.0, 0.0)
                    .size(long, 1.5)
                    .linear_gradient(across, [(0.0, paper.alpha(0.0)), (0.5, paper.alpha(0.3)), (1.0, paper.alpha(0.95))]),
            )
    };
    let light = el()
        .key("trail")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radius(CORNER)
        .clip_rounded(CORNER)
        .inert()
        .a11y_hidden()
        .child(trail("playing", &heads.playing, &heads.playing_opacity))
        .child(trail("scrubbing", &heads.scrubbing, &heads.scrubbing_opacity));
    let rolling = |key: &str, line: &crate::state::SeekLine, seen: &rune::Live<f32>, disc: El| {
        el().key(format!("record-{key}"))
            .absolute(CORNER - R, ROOM - R)
            .size(2.0 * R, 2.0 * R)
            .live_offset(&line.knob)
            .live_opacity(seen)
            .child(el().key("turning").size(2.0 * R, 2.0 * R).live_rotation(&line.roll).child(disc))
            .inert()
            .a11y_hidden()
    };
    let track = ui.player.track();
    let dragged = pressing(ui, copy(ui, track, R));
    let over = el()
        .key("record-line")
        .absolute(0.0, 0.0)
        .w_full()
        .h(ROOM + R)
        .child(rolling("playing", &heads.playing, &heads.playing_opacity, pressing(ui, cover(ui, true, 2.0 * R, R))))
        .child(rolling("scrubbing", &heads.scrubbing, &heads.scrubbing_opacity, dragged))
        .child(seek_slider_in(ui, PREFIX, w, SeekLook::Bare(2.0 * R)).absolute(CORNER, ROOM - R));
    let contents = el()
        .key("trail-contents")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(sliding(start, end, end_w, None))
        .child(el().key("record-over").pin(Some(0.0), Some(-ROOM), Some(0.0), None).h(ROOM + R).clip_rounded(0.0).child(over));
    (vec![main_glass(fit, CORNER)], el().key("trail-parts").absolute(0.0, 0.0).w_full().h_full().child(light).child(contents))
}

fn copy(ui: &Ui, track: Option<&Arc<TrackRef>>, r: f32) -> El {
    artwork(ui, track.and_then(|track| track.artwork.as_ref()), 2.0 * r, r).transition(Transition::none())
}

/// A cover as the label of a small record: its groove, its rim and its hole.
fn pressing(ui: &Ui, cover: El) -> El {
    const R: f32 = ROLL_RADIUS;
    let ring = |inset: f32, ink: Color| {
        el().absolute(inset, inset).size(2.0 * (R - inset), 2.0 * (R - inset)).radius(R - inset).border(1.0, ink).inert()
    };
    col()
        .key("pressing")
        .size(2.0 * R, 2.0 * R)
        .child(cover)
        .child(ring(0.0, Color::WHITE.alpha(0.34)).key("rim"))
        .child(ring(5.0, Color::BLACK.alpha(0.16)).key("groove"))
        .child(
            el().key("hole")
                .absolute(R - 3.5, R - 3.5)
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(ui.room.stage())
                .border(1.5, ui.room.light()[2])
                .inert(),
        )
}

/// The parts the card holds as lines, in their order.
pub fn lines(ui: &Ui, missing: Parts) -> Vec<Tool> {
    let mut lines = Vec::new();
    if let Some(track) = ui.player.track() {
        if missing.has(Parts::FAVOURITE) {
            lines.push(favourite_tool(ui, PREFIX, track));
        }
        if missing.has(Parts::SAVE) {
            lines.extend(save_tool(ui, PREFIX, track));
        }
    }
    let [lyrics, queue, full] = view_tools(ui, PREFIX, true);
    for (part, tool) in [(Parts::LYRICS, lyrics), (Parts::QUEUE, queue), (Parts::FULL, full)] {
        if missing.has(part) {
            lines.push(tool);
        }
    }
    lines
}

/// How far over its button a menu of the docked player opens, to be clear of the glass.
pub fn clear_of_glass(ui: &Ui, window_w: f32) -> f32 {
    let Fit { style, w, .. } = fit(ui, window_w);
    let button = match style {
        PlayerStyle::Classic if Classic::at(true, w).compact => 41.0,
        PlayerStyle::Classic => 30.0,
        PlayerStyle::Slim => 23.0,
        PlayerStyle::Trail => 28.0,
        PlayerStyle::Capsule | PlayerStyle::Islands | PlayerStyle::Pocket => 20.0,
    };
    button + 8.0
}

const _: () = assert!(CLASSIC_H == HOST_H, "every style stands in the same room");
