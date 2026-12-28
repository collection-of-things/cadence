//! Covers that end in the liquid. A cover arrives as every other does, whole and square, and melts
//! once it is there. When it leaves for another style it is whole again and travels.

use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, PI};
use std::hash::{DefaultHasher, Hash, Hasher};

use cadence_protocol::QueueItem;
use cadence_ui::Ui;
use cadence_ui::prefs::NowPlayingStyle;
use cadence_widgets::motion;
use rune::{Anim, Curve, Easing, El, Transition, Tx, el};

use super::covers::picture;
use super::plan::Plan;
use super::rooms::Melt;
use crate::Lyrics;

/// When the flight is as good as over.
const LANDS_S: f64 = 0.26;

#[derive(Default)]
pub struct Melting {
    style: Option<NowPlayingStyle>,
    landed: bool,
    /// Nothing travels with Reduce Motion, so there is no flight to wait for.
    still: Cell<bool>,
}

pub fn stand_still(ui: &Ui, reduced: bool) {
    ui.feature::<Lyrics>().melting.still.set(reduced);
}

pub fn still(ui: &Ui) -> bool {
    ui.feature::<Lyrics>().melting.still.get()
}

pub fn landed(ui: &Ui) -> bool {
    let melting = &ui.feature::<Lyrics>().melting;
    melting.landed || melting.still.get()
}

/// Notice that the page opened or its style changed: the cover is under way.
pub fn follow(ui: &mut Ui, tx: &mut Tx) {
    let style = ui.now_playing_open().then_some(ui.prefs.now_playing_style);
    let moves = ui.moves();
    let melting = &mut ui.feature_mut::<Lyrics>().melting;
    if melting.style == style {
        return;
    }
    let melts = |style: Option<NowPlayingStyle>| matches!(style, Some(NowPlayingStyle::Shore | NowPlayingStyle::Atrium));
    // From one of the two to the other it stays melted on its way.
    let stays = melting.landed && melts(melting.style) && melts(style);
    melting.style = style;
    melting.landed = !moves || stays;
    if moves && !stays && style.is_some() {
        ui.after(tx, ("npf-cover-melts", 0), LANDS_S, |ui, tx| {
            tx.animated();
            !std::mem::replace(&mut ui.feature_mut::<Lyrics>().melting.landed, true)
        });
    }
}

/// From 0 to 1 and back without a visible beginning or end.
fn eased<const N: usize>(from: f32, to: f32, rising: bool) -> [(f32, f32); N] {
    std::array::from_fn(|i| {
        let t = i as f32 / (N - 1) as f32;
        let ease = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        (from + (to - from) * t, if rising { ease } else { 1.0 - ease })
    })
}

fn mask(cover: El, melt: Melt, [width, height]: [f32; 2]) -> El {
    match melt {
        Melt::Bay { centre, reach } => {
            // The bay gives the shore its curve. The other ramp makes sure that nothing is left of
            // the cover at its straight edge, above and below the bay.
            cover.cutout_circle(centre, reach, reach * 1.42).mask_linear(FRAC_PI_2, eased::<9>(0.6, 1.0, false))
        }
        Melt::Bays => {
            let reach = height * 0.95;
            let bay = |x: f32| ([x, height * 0.47], reach, reach * 1.34);
            let edges: Vec<_> = eased::<8>(0.0, 0.24, true).into_iter().chain(eased::<8>(0.76, 1.0, false)).collect();
            cover.cutout_circles([bay(-reach), bay(width + reach)]).mask_linear(FRAC_PI_2, edges)
        }
        Melt::Sides => {
            let stops: Vec<_> = eased::<8>(0.0, 0.36, true).into_iter().chain(eased::<8>(0.64, 1.0, false)).collect();
            cover.mask_linear(FRAC_PI_2, stops)
        }
        Melt::Foot => cover.mask_linear(PI, eased::<9>(0.52, 1.0, false)),
    }
}

/// The cover of the song that is on, melted. It is the same one for the songs of an album.
pub fn melted(ui: &Ui, plan: &Plan, item: &QueueItem, side: f32) -> Option<El> {
    let (melt, [x, y, width, height]) = (plan.room.melt?, plan.cover?);
    let track = &item.track;
    let mut hash = DefaultHasher::new();
    track.artwork.as_ref().map(|artwork| &artwork.url).hash(&mut hash);
    // One dissolves into the next: the same curve both ways, added up, so nothing shows through halfway.
    let turn = Curve::tween(if ui.moves() { 0.42 } else { 0.16 }, motion::EASE_OUT);
    let name = track.album.as_deref().unwrap_or(&track.title);
    let cover = picture(ui, track, side)
        .key(format!("cover-melted-{:x}", hash.finish()))
        .role("img")
        .label(format!("{name} artwork"))
        .absolute(x, y)
        .size(width, height)
        .frame_motion(motion::COVER_FLIGHT)
        .transition(Transition::opacity())
        .transition_motion(turn, turn);
    let layer = el()
        .key("npf-melted")
        .absolute(0.0, 0.0)
        .size(x + width, y + height)
        .dissolve()
        // It is there at once, under the whole cover, which then fades from it. It leaves as quickly
        // as everything else that belongs to one style.
        .opacity(if landed(ui) { 1.0 } else { 0.0 })
        .opacity_motion(Anim::INSTANT)
        .transition(Transition::asymmetric(Transition::none(), Transition::opacity()))
        .transition_motion(Anim::INSTANT, Curve::tween(0.1, Easing::EASE_OUT));
    Some(layer.child(mask(cover, melt, [width, height])))
}
