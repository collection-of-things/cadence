//! The top of an artist page: their picture across the stage, melting into the light
//! behind the page, with the name set over it.
//!
//! The picture sits behind the page's scroller, not in it. The page keeps its fade under the top
//! bar while the picture reaches the stage's top edge, and scrolling moves it at its own pace.
//! Everything that follows the scroll is a [`Live`] value, so no view runs for it.

use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

use cadence_protocol::ArtworkRef;
use cadence_ui::{Ui, metrics, tokens, tokens::font};
use rune::{Align, Anim, Color, Cursor, Cx, El, IntersectionSpec, Live, Pixels, SurfaceFit, Transition, Tx, col, el, row, text};

use crate::cards::Press;
use crate::stage::{ScrollMem, page_scroll_watched, stage_pad};
use crate::state::WidgetsState;
use crate::{Icon, art, icon, motion};

/// The part of the stage's height the header takes, so that the first songs show under it.
const SHARE: f32 = 0.54;
const MIN_H: f32 = 330.0;
const MAX_H: f32 = 760.0;
/// The picture ends this much lower than the header, already faint, behind what follows.
const RUN_ON: f32 = 1.16;
/// The picture moves this much for each point the page scrolls.
const PARALLAX: f32 = 0.42;

/// The picture's place, as the scroll sets it.
#[derive(Clone)]
pub(crate) struct HeroMotion {
    offset: Live<[f32; 2]>,
    opacity: Live<f32>,
    scale: Live<f32>,
}

impl HeroMotion {
    pub(crate) fn new() -> Self {
        Self { offset: Live::new([0.0, 0.0]), opacity: Live::new(1.0), scale: Live::new(1.0) }
    }

    /// With `moves` off the picture keeps the page's own pace, as if it were in it.
    fn follow(&self, scrolled: f32, height: f32, moves: bool) {
        let gone = scrolled.max(0.0);
        self.offset.set([0.0, -gone * if moves { PARALLAX } else { 1.0 }]);
        self.opacity.set(1.0 - ((gone - height * 0.12) / (height * 0.62)).clamp(0.0, 1.0));
        // Pulled past its top, the page opens a gap that the picture grows to fill.
        self.scale.set(1.0 + (-scrolled).max(0.0) / height);
    }
}

/// The picture behind a header.
pub enum HeroPicture<'a> {
    /// A photograph wider than it is high, across the whole stage.
    Wide(&'a ArtworkRef),
    /// A square portrait or cover, on the right with its near edge dissolved.
    Square(&'a ArtworkRef),
}

/// What the header says.
pub struct Hero<'a> {
    pub name: &'a str,
    /// The quiet line under the name.
    pub meta: String,
    /// `None` leaves the page's colour alone there, while the page still loads for example.
    pub picture: Option<HeroPicture<'a>>,
    /// The row of buttons.
    pub actions: El,
}

/// How high the header is on a stage of this height.
pub fn hero_height(stage_h: f32) -> f32 {
    (stage_h * SHARE).clamp(MIN_H, MAX_H).round()
}

/// A page under a header: `body` follows it in the same scroller, keyed `key`.
pub fn hero_page(ui: &Ui, cx: &mut Cx<Ui>, key: String, mem: &Rc<RefCell<ScrollMem>>, hero: Hero<'_>, body: El) -> El {
    let (window_w, window_h) = cx.window_size();
    let (stage_w, stage_h) = (ui.stage_w(window_w), window_h - 2.0 * metrics::GAP);
    let height = hero_height(stage_h);
    let pad = stage_pad(ui, cx);
    let moving = ui.feature::<WidgetsState>().hero.clone();

    // Beside a portrait the name keeps clear of the face.
    let share = if matches!(hero.picture, Some(HeroPicture::Square(_))) { 0.68 } else { 0.86 };
    let size = name_size(hero.name, stage_w, (stage_w - 2.0 * pad) * share);
    let shade = Color::BLACK.alpha(0.32);
    let name = text(hero.name.to_owned())
        .key("hero-name")
        .role("heading")
        .level(1)
        .font(font::hero(size, 750.0))
        .color(tokens().t1)
        .text_shadow(0.0, 2.0, 22.0, shade)
        .max_lines(2)
        .max_w((stage_w - 2.0 * pad) * 0.9);
    let meta = text(if hero.meta.is_empty() { "\u{a0}".to_owned() } else { hero.meta })
        .key("hero-meta")
        .font(font::lead(500.0))
        .color(tokens().on_media_2)
        .text_shadow(0.0, 1.0, 10.0, shade)
        .truncate()
        .mt(10.0);
    // The top bar takes over the name and Play once the buttons are under it, so that there is
    // never a second Play on screen.
    let page_key = key.clone();
    let under_bar = IntersectionSpec::new().root_margin([-(metrics::GAP + metrics::TOPBAR_H), 0.0, 0.0, 0.0]).threshold(0.0);
    let actions = hero.actions.mt(20.0).on_intersection(under_bar, move |ui: &mut Ui, seen, tx: &mut Tx| {
        let gone = &mut ui.feature_mut::<WidgetsState>().hero_gone;
        let next = (seen.intersection_ratio <= 0.0).then(|| page_key.clone());
        if *gone == next {
            tx.live_only();
        } else {
            *gone = next;
            tx.animated();
        }
    });
    let words = col().key("hero").w_full().h(height).justify_end().px(pad).pb(30.0).child(name).child(meta).child(actions);

    let content = col().key("hero-content").w_full().pb(cadence_ui::metrics::PLAYER_CLEAR + 48.0).child(words).child(body.px(pad));
    let (follow, moves) = (moving.clone(), ui.moves());
    let page = page_scroll_watched(ui, key, mem, content, move |at| follow.follow(at.offset[1], height, moves));

    let picture = hero.picture.map(|picture| {
        let height = (height * RUN_ON).round();
        let (artwork, width) = match picture {
            HeroPicture::Wide(artwork) => (artwork, stage_w),
            // On a stage this narrow a square picture spans it anyway.
            HeroPicture::Square(artwork) => (artwork, if stage_w < height * 1.3 { stage_w } else { height }),
        };
        // No larger than what it shows: the compositor keeps still parts of the window, and a fading
        // layer that grew over them would cost it all of them.
        el().key("hero-picture")
            .pin(None, Some(0.0), Some(0.0), None)
            .size(width, height)
            .origin(if width < stage_w { 1.0 } else { 0.5 }, 0.0)
            .live_offset(&moving.offset)
            .live_opacity(&moving.opacity)
            .live_scale(&moving.scale)
            .animated_changes()
            .inert()
            .a11y_hidden()
            .child(backdrop(ui, artwork, width, height, width < stage_w))
    });
    el().key("hero-page").w_full().h_full().children(picture).child(page)
}

/// The largest size at which the name fits `room` on one line, down to one that wraps instead.
fn name_size(name: &str, stage_w: f32, room: f32) -> f32 {
    let largest = (stage_w * 0.074).clamp(44.0, 118.0);
    // The heavy cut runs a little over half its size a letter; East Asian letters are square.
    let letters: f32 = name.chars().map(|c| if c as u32 >= 0x2e80 { 1.0 } else { 0.55 }).sum();
    (room / letters.max(1.0)).clamp(largest * 0.55, largest).round()
}

/// The picture and what makes it a ground for the page. With `beside`, its near edge dissolves.
fn backdrop(ui: &Ui, artwork: &ArtworkRef, width: f32, height: f32, beside: bool) -> El {
    let image =
        art::photo(ui, artwork, width.max(height), |pixels| el().w(width).h(height).children(pixels.map(|pixels| photograph(ui, &pixels))));
    let layer = |key: &'static str| el().key(key).absolute(0.0, 0.0).size(width, height);
    // The top bar's buttons sit on this strip.
    let strip = [(0.0, Color::BLACK.alpha(0.34)), (110.0 / height, Color::TRANSPARENT)];
    let mut whole = el().key("whole").size(width, height).child(image).child(layer("strip").linear_gradient(PI, strip));
    if beside {
        let across = [(0.0, 0.0), (0.08, 0.05), (0.2, 0.26), (0.34, 0.6), (0.48, 0.88), (0.6, 1.0), (1.0, 1.0)];
        whole = whole.mask_linear(FRAC_PI_2, across);
    } else {
        // The name needs a quiet ground at the lower left whatever the photograph has there.
        let ground = [(0.0, Color::BLACK.alpha(0.42)), (0.3, Color::BLACK.alpha(0.24)), (0.62, Color::TRANSPARENT)];
        whole = whole.child(layer("ground").linear_gradient(FRAC_PI_2, ground));
    }
    // An eased fall: a straight ramp shows a band where it starts and an edge where it ends.
    let down = [(0.0, 1.0), (0.42, 1.0), (0.55, 0.9), (0.67, 0.68), (0.78, 0.4), (0.88, 0.16), (0.95, 0.04), (1.0, 0.0)];
    el().key("melt").size(width, height).mask_linear(PI, down).child(whole)
}

/// The picture settles into place as it appears.
fn photograph(ui: &Ui, pixels: &Pixels) -> El {
    let enter = if ui.moves() { motion::HERO } else { Anim::INSTANT };
    el().key("photograph")
        .w_full()
        .h_full()
        .pixels_fit(pixels, SurfaceFit::Fill)
        // Faces are in the upper part of a portrait, so a crop takes from its foot.
        .surface_anchor(Align::Center, Align::Start)
        .transition(Transition::opacity().combined(Transition::scale(1.035)))
        .transition_motion(enter, motion::FADE)
}

/// The page's name in the top bar once its own has scrolled away, after a small play button.
pub struct BarTitle<'a> {
    /// The scroller key given to [`hero_page`].
    pub page: &'a str,
    pub name: &'a str,
    pub playing: bool,
    /// `None` while there is nothing to play.
    pub play: Option<Press>,
    /// The width the bar has for it. Too little, and it stays away.
    pub room: f32,
}

pub fn bar_title(ui: &Ui, title: BarTitle<'_>) -> El {
    if title.room < 110.0 || ui.feature::<WidgetsState>().hero_gone.as_deref() != Some(title.page) {
        return el();
    }
    let play = title.play.map(|play| {
        el().key("hero-bar-play")
            .role("button")
            .label(format!("{} {}", if title.playing { "Pause" } else { "Play" }, title.name))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(28.0, 28.0)
            .radius(14.0)
            .center()
            .fill(ui.paper())
            .hover_fill(Color::WHITE)
            .hover_motion(motion::CONTROL, motion::CONTROL)
            .press_scale(0.94)
            .press_motion(motion::PRESS, motion::PRESS)
            .focus_ring(2.0, 2.0, tokens().focus_ring)
            .no_window_drag()
            .child(icon(if title.playing { Icon::Pause } else { Icon::Play }, 13.0, ui.accent_ink()))
            .on_press(play)
    });
    let enter = if ui.moves() { motion::REVEAL_MOVE } else { Anim::INSTANT };
    let line = row()
        .key("hero-bar-title")
        .max_w(title.room)
        .center_y()
        .gap(8.0)
        .transition(Transition::opacity().combined(Transition::offset(0.0, 7.0)))
        .transition_motion(enter, motion::FADE)
        .children(play)
        .child(text(title.name.to_owned()).font(font::body(650.0)).color(tokens().t1).shrink().min_w(0.0).truncate());
    el().key("hero-bar").child(line)
}
