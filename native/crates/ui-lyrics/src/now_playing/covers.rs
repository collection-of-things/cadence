//! The covers of Now Playing. All styles draw the same elements, one for each song near the one
//! that is on, and only place them differently. So a cover travels when the style or the song
//! changes, and can be sent somewhere else on its way.

use cadence_protocol::{QueueItem, TrackRef};
use cadence_ui::Ui;
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui_player::{around_current, cover_flight};
use cadence_widgets::{Icon, art, icon, motion};
use rune::{Anim, Color, Cursor, Curve, El, Shadow, SurfaceFit, Transition, Tx, el};

use super::melt;
use super::plan::{Place, Plan};

/// How a cover stands compared to the one that is on, `away` places before or after it.
#[derive(Clone, Copy)]
struct Slot {
    /// In covers, from the middle of the one that is on.
    shift: f32,
    scale: f32,
    turn: f32,
    /// How much of its light the cover loses.
    shade: f32,
    shown: bool,
}

/// The size of the second cover to each side in the Deck.
const FAR_SCALE: f32 = 0.56;

fn slot(style: NowPlayingStyle, away: i32) -> Slot {
    let side = away.signum() as f32;
    if away == 0 {
        return Slot { shift: 0.0, scale: 1.0, turn: 0.0, shade: 0.0, shown: true };
    }
    if style != NowPlayingStyle::Deck {
        // Where a skipped song's cover goes, and the next one comes from.
        return Slot { shift: side * 0.16, scale: 0.9, turn: 0.0, shade: 0.0, shown: false };
    }
    let (shift, scale, shade) = match away.abs() {
        1 => (0.8, 0.74, 0.3),
        2 => (1.36, FAR_SCALE, 0.52),
        _ => (1.76, 0.42, 0.7),
    };
    Slot { shift: side * shift, scale, turn: side * -0.34, shade, shown: away.abs() <= 2 }
}

/// How far from the current song covers are kept: one more than the Deck shows, so that a cover
/// has a place to come from. The other styles keep them too, for the Deck to be dealt from.
const REACH: usize = 3;

pub fn covers(ui: &Ui, plan: &Plan, w: f32, h: f32) -> El {
    let layer = el().key("npf-art").absolute(0.0, 0.0).size(w, h);
    let Some([x, y, width, height]) = plan.cover else { return layer };
    // Only a cover that melts may be cut to another shape than a square.
    let side = width.max(height);
    let layer = if plan.room.melt.is_some() { layer.paint_order(-1) } else { layer };
    let near = around_current(ui, REACH);
    let loads = if plan.style == NowPlayingStyle::Deck && !plan.snug { REACH } else { 1 };
    // Asked for from here, because a hidden cover is not on screen to ask for itself. The songs on
    // both sides are asked for as large as they get, to be there when they are played.
    let mut soon: Vec<_> = near
        .iter()
        .filter(|(away, _)| away.unsigned_abs() as usize <= loads)
        .filter_map(|(away, item)| Some((item.track.artwork.as_ref()?, if away.abs() <= 1 { side } else { side * FAR_SCALE })))
        .collect();
    soon.sort_unstable_by(|(a, a_side), (b, b_side)| a.url.cmp(&b.url).then(b_side.total_cmp(a_side)));
    soon.dedup_by(|(a, _), (b, _)| a.url == b.url);
    let wants = soon.into_iter().map(|(artwork, side)| art::wants_cover(ui, artwork, side));
    let melted = near.iter().find(|(away, _)| *away == 0).and_then(|(_, item)| melt::melted(ui, plan, item, side));
    layer.children(wants).children(melted).children(near.iter().map(|(away, item)| cover(ui, plan, *away, item, [x, y, width, height])))
}

fn cover(ui: &Ui, plan: &Plan, away: i32, item: &QueueItem, [x, y, width, height]: Place) -> El {
    let side = width.max(height);
    let track = &item.track;
    let mut slot = slot(if plan.snug { NowPlayingStyle::Gallery } else { plan.style }, away);
    let here = away == 0;
    let left = x + slot.shift * side;
    let half = side * slot.scale / 2.0;
    slot.shown &= left + side / 2.0 + half <= plan.covers_end;
    // A paused song's cover steps back.
    let melts = plan.room.melt.is_some();
    slot.shown &= !(melts && melt::landed(ui));
    let rests = here && !ui.player.shows_pause() && plan.style != NowPlayingStyle::Verse && !melts;
    let scale = if rests { slot.scale * 0.94 } else { slot.scale };
    let radius = plan.cover_radius;
    let lift = (side / 480.0).clamp(0.12, 1.0);
    let fade = Curve::tween(0.24, motion::EASE_OUT);
    let mut cover = picture(ui, track, side)
        .key(cover_flight(&item.queue_id))
        .absolute(left, y)
        .size(width, height)
        .radius(radius)
        .frame_motion(motion::COVER_FLIGHT)
        .scale(scale)
        .scale_motion(motion::COVER_FLIGHT)
        .opacity(if slot.shown { 1.0 } else { 0.0 })
        // The melted cover is in its place already when nothing travels.
        .opacity_motion(if melts && melt::still(ui) { Anim::INSTANT } else { Anim::new(fade) })
        .paint_order(10 - away.abs().min(9) as i16)
        .box_shadow(Shadow { y: 2.0, blur: 8.0, spread: -1.0, color: Color::BLACK.alpha(0.3), ..Shadow::default() })
        .box_shadow(Shadow {
            y: 30.0 * lift,
            blur: 64.0 * lift,
            spread: -16.0 * lift,
            color: Color::BLACK.alpha(0.55),
            ..Shadow::default()
        })
        .shadow_outside()
        .transition(Transition::opacity())
        .transition_motion(fade, Anim::INSTANT)
        .child(
            // The edge that catches the light, and the shade of a cover that is not on.
            el().key("edge")
                .absolute(0.0, 0.0)
                .size(width, height)
                .frame_motion(motion::COVER_FLIGHT)
                .radius(radius)
                .fill(Color::BLACK.alpha(slot.shade))
                .border(1.0, Color::WHITE.alpha(0.1))
                .a11y_hidden(),
        );
    if plan.style == NowPlayingStyle::Deck && !plan.snug {
        cover = cover.perspective(side * 3.0).rotate_y(slot.turn).rotate_y_motion(motion::COVER_FLIGHT);
    }
    if melts {
        // It only carries the cover here. The one that melts is there to be named.
        let flies = cover.inert().a11y_hidden();
        return if here { flies.matched(cover_flight(&item.queue_id)).matched_motion(motion::COVER_FLIGHT) } else { flies };
    }
    if here {
        let name = track.album.as_deref().unwrap_or(&track.title);
        return cover
            .role("img")
            .label(format!("{name} artwork"))
            .matched(cover_flight(&item.queue_id))
            .matched_motion(motion::COVER_FLIGHT);
    }
    if !slot.shown || plan.style != NowPlayingStyle::Deck {
        return cover.inert().a11y_hidden();
    }
    let queue_id = item.queue_id.clone();
    // macOS picks a tooltip by its rectangle, so of covers that overlap only the front one has it.
    let cover = if away.abs() == 1 { cover.help(track.title.clone()) } else { cover };
    cover
        .role("button")
        .label(format!("Play {}", track.title))
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(2.0, 3.0, cadence_ui::tokens().focus_ring)
        .hover_scale(1.04)
        .on_press(move |ui: &mut Ui, _: &mut Tx| ui.play_queue_id(queue_id.clone()))
}

pub(super) fn picture(ui: &Ui, track: &TrackRef, side: f32) -> El {
    let blank = || {
        // A sheet of glass over the colours, rather than a dark hole in them.
        el().fill(Color::BLACK.alpha(0.12)).gradient(Color::WHITE.alpha(0.24), Color::WHITE.alpha(0.08)).center().child(icon(
            Icon::Note,
            side * 0.34,
            Color::WHITE.alpha(0.6),
        ))
    };
    track
        .artwork
        .as_ref()
        .and_then(|artwork| art::cover_pixels(ui, artwork, side))
        .map_or_else(blank, |pixels| el().pixels_fit(&pixels, SurfaceFit::Fill))
}
